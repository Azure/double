# Portal extension host design

This page describes the design for the browser side of [portal extensions](portal-extensions.md): the script that the portal shell loads, how it mounts what installed providers add, and how a provider's module is written. The extension host in [`portal/extensions`](../../portal/extensions) holds the host, its registry, its resource panel, its [page host](../../portal/extensions/page-host.js), its [drawing helpers](../../portal/extensions/ui.js), and its tests. The `azure-double-portal-extension` crate embeds the host's built files from `portal/extensions/dist` in [`src/host.rs`](../../crates/azure-double-portal-extension/src/host.rs) and serves them under `/extensions/`.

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
        Note over Host,Module: A blade's module loads only when a person opens its tab,<br/>and a page's module loads only when its address opens
    end
```

The descriptor is the JSON that [portal extensions](portal-extensions.md#the-descriptor) describes. The server serves each module from `./extensions/{provider}/`.

The host publishes `window.portalExtensions` as soon as it has the registry, before any header action finishes mounting.

| Member | What it is |
|---|---|
| `started` | A promise that resolves once `registry`, `loadModule`, and `openResource` are set. It doesn't wait for a header action |
| `ready` | A promise that resolves when every header action has finished mounting or failed |
| `registry` | The parts that passed the host's checks: the providers, the tabs, the pages, the header actions, the search providers, and the `refused` list |
| `loadModule(part)` | Imports a declared part's module from the portal's own origin, once, and refuses any other origin. The portal's search box passes it to `runSearch` |
| `openResource(target)` | Opens the resource panel for `{ id, type, name }` and selects the first tab |

A header action that never finishes mounting leaves its own slot empty and `ready` pending. The other header actions, the resource panel, and `openResource` don't wait for it.

## The registry the host builds

The host builds its own registry from what the server sends, so a descriptor from an older or newer server still works. The rules are the structural ones, and the host is more lenient about words than the crate. It refuses a part with a bad id, a module outside the provider's folder, a module that isn't a script ending in `.js` or `.mjs`, a tab without a title or a valid `appliesTo`, a page without a title or a summary, a header action without a label, or a search provider without a scope. It fills a missing provider title from the provider's name and a missing search label from its scope. It lists the declarations that pass, drops the refused one, and writes each refusal to the browser console, so one bad declaration doesn't remove the other providers' parts.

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

A module is an ES module that the provider ships. A tab, a page, or a header action exports `mount(root, context)` and may return a function that removes what it added. The host calls that function when a person closes the panel, selects another tab, or leaves the page. A search module exports `search(query, { signal, limit })`.

The `context` is the module's view of the portal, and it is frozen.

| Member | What it does |
|---|---|
| `provider` | The provider's name. |
| `api.fetch(path, init)` | Calls the portal's own JSON API. [What a provider module can do](#what-a-provider-module-can-do) gives the exact scope. |
| `ui` | The portal's drawing helpers: `h` builds elements; `icon`, `iconButton`, `button`, and `tooltip` draw Fluent-styled controls with their accessible names; `field`, `group`, and `table` lay out a form and a list, as [the controls a module draws](#the-controls-a-module-draws) describes; `formatTime` writes a time; and `uniqueId` makes an id. |
| `announce(message)` | Speaks a message to screen readers through a polite live region. |
| `navigate(hash)` | Moves to an address inside the portal, such as `#resource?id=…`. |
| `routes.listen(route, handler)` and `routes.clear(route)` | Follow and clear an address route that the module adds, so the back button works. The routes `resource` and `page` are the portal's own, and a call that uses one throws, so one module can't close the resource panel or the open page. A listener that throws is reported to the console and skipped, and the other listeners and the portal's routes keep working |
| `overlay(element)` | Mounts a drawer or dialog in the portal's overlay layer, outside the header, and returns a function that removes it. |

A tab's module also receives `resource`, the `{ id, type, name }` it is showing, and `close`, which closes the panel. A page's module also receives `page`, which [the pages section](#pages) describes.

A header action that fails to load shows `<label> is unavailable` and the page keeps working. A tab that fails shows a message bar that reads `<title> could not load. Close the panel and open it again to retry.`, writes the error to the browser console, and the other tabs stay available. A page that fails shows the same kind of message bar in place of its content, and the portal's navigation keeps working.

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

## Pages

A provider's page has a navigation entry and a view of its own. The portal's navigation rail lists each provider that adds pages as a group, labelled with the provider's title, with one link per page under it. The links come after the portal's own links, and the portal's own links keep their order.

A page's address is `#page?provider=…&id=…`. While it is open, the page takes the place of the portal's own content: the **Test double** notice stays, and under it the host draws the page's heading, the summary from its declaration, and the content that the provider's module draws. The page's module loads when its address opens, and not before. The portal's own content is hidden, not removed, and it returns when the person goes back, with its navigation entry marked as current again and the page title restored.

![Page in the light theme, opened from the Board entry of the fictional sample service, with callouts on the navigation entry, the heading, the summary, the first group, the search field with its tooltip showing, and the table.](../images/portal-extensions-page-light-1280.png)

![Page in the dark theme with the same six callouts.](../images/portal-extensions-page-dark-1280.png)

1. The service's group in the navigation rail holds the **Board** entry, marked as the current page.
2. The heading is the page's title.
3. The summary says what the page is for.
4. Each group of controls sits under a heading and a line that says what the controls configure.
5. Every control has a label, and its tooltip says what it controls. The tooltip opens on hover and on keyboard focus, and Escape closes it.
6. The table has a caption and column headings. A list with no rows says why it is empty and what to do.

At 390 pixels wide the navigation rail turns into a row above the page, the controls take the full width, and a wide table scrolls inside its own labelled region, so the page never scrolls sideways.

![Page in the dark theme at 390 pixels wide, with the Board entry in the navigation and the first group of controls under the Test double notice.](../images/portal-extensions-page-dark-390.png)

A page's module receives `context.page`, which is frozen:

| Member | What it does |
|---|---|
| `id` and `title` | The page's id and title from its declaration |
| `params` | The address's parameters other than `provider` and `id`, as a `URLSearchParams` that follows the address |
| `set(values, { replace })` | Changes parameters in the address. An empty value removes a parameter. With `replace`, the address changes without a history entry, which suits a filter that a person types into. After the person leaves the page, `set` does nothing, so a delayed call can't rewrite the address of whatever is open |
| `listen(handler)` | Calls `handler` when the back button or a link changes the page's parameters. It isn't called for a `set` with `replace`, and the page isn't mounted again |

A link that stays on the same page, such as **Skip to content**, changes the address to `#content`. No listener hears that address, so it doesn't count as a route: the open page stays, with what a person typed into it. An address that waits like this reaches a listener that a module adds later.

A person arrives at a page in one of two ways. A link or the back button moves focus to the page's heading, so a keyboard user starts at the top of the new content. An address that the portal opens with leaves focus where the browser puts it.

An address for a page that no installed provider adds, such as a link from a service that is no longer installed, shows **This page isn't available**, says that the service that adds the page isn't installed, links to the overview, and requests no module. A page whose module fails to load keeps its heading and summary, shows a message bar that reads `<title> could not load`, and leaves the rest of the portal working.

### What the page host changes in the shell

The page host doesn't edit the shell's source. It changes the shell's page at run time, in three ways, and each way is undone when the address leaves the page.

| Change | Impact | Containment |
|---|---|---|
| Adds a group to the navigation rail for each provider that adds pages | The rail grows by one group per provider | A provider that isn't installed adds no group. If the host fails to start, the rail is the shell's own |
| Hides the shell's own content under `main` while a page is open | The overview isn't visible while a page is open | The content is hidden by an attribute, not removed, and the attribute is removed when the address leaves the page. The **Test double** notice is never hidden |
| Sets the page title and moves focus to the page's heading | The browser tab shows the page's title while the page is open | The title returns to the shell's title when the address leaves the page |

## The controls a module draws

A module draws forms and lists with the host's helpers, so that every extension has the same inputs, tooltips, and tables in both themes and none ships its own styling. The host defines these Fluent components: avatar, badge, button, checkbox, counter badge, divider, drawer, dropdown, field, listbox, message bar, option, spinner, switch, tab, tablist, text input, text area, and tooltip. Every color comes from a Fluent theme token, so a module follows the light and dark themes without a rule of its own.

| Helper | What it draws |
|---|---|
| `ui.group({ title, text, children })` | A fieldset with a legend and a line that says what the group configures. Assistive technology announces the legend with each control in the group |
| `ui.field({ label, description, control })` | One text input, text area, checkbox, switch, or dropdown with its label and a tooltip. The label is required, and the description says what the control changes |
| `ui.tooltip(anchor, text)` | A tooltip for a button or another control. It opens on hover and keyboard focus, Escape closes it, and the browser reads its text as the control's description |
| `ui.table({ caption, columns, rows, empty })` | A table with a caption, column headings, an optional row heading column, and an explained empty state |

Two behaviors of Fluent web components 3.2.5 decide how the helpers work:

- **A table is native.** The components include no table or data grid, so `ui.table` draws a native `table` inside a labelled region that scrolls sideways on a narrow window and takes keyboard focus. The shell's table styles apply to it.
- **A description reaches the editable element from the inside.** A tooltip sets `aria-describedby` on the component's outer element, and a text input or text area keeps its editable element in its own shadow tree, where an outside id can't reach. The helper adds a hidden description line inside that shadow tree and points the editable element at it, and the tooltip still opens from the outside. A checkbox, a switch, and a button take their description from the tooltip directly. Their labels are native `label` elements that point at them, because the components draw no label of their own for these two.

`host.css` styles only the helpers' own classes: the page, the group's text, the field, the check row, the actions row, and the table's region, plus the layout of the host's Fluent components. It doesn't restyle native controls. The shell's `shell.css` styles the native `fieldset`, `legend`, `button`, `table`, `th`, and `td` elements, and the native `input`, `select`, and `textarea` elements, with the same theme tokens, and the helpers rely on it for the group and the table. A module that draws a native control gets the shell's style, and a module that needs a form control uses the Fluent components above.

## The header action

A provider's one header action sits on the right side of the portal header, after the portal's own links in the keyboard order. The label is its accessible name, and the same text is its tooltip.

![Portal header in the dark theme with keyboard focus on the header action of the sample provider, marked by callout 1, at the right of the header.](../images/portal-extensions-header-dark-1280.png)

1. The header action is the third control in the keyboard order, after **Skip to content** and **Azure Double**. Its focus ring is the Fluent double ring: a white outline with the theme's focus color inside it. The values are fictional sample data.

## Search providers

A search provider answers one scope of the portal's search box. The host lists the search declarations on `window.portalExtensions.registry.searchProviders` and publishes its module loader as `window.portalExtensions.loadModule`. The portal's [search box](../portal.md#search-the-local-cloud) in the page header is the caller: it calls the `runSearch` helper in `registry.js` with that registry and loader, and shows one group for each scope after its own groups of services, resource types, and resources. The host itself doesn't call `runSearch` and doesn't draw a search box.

`runSearch(registry, query, { load, limit, timeoutMs })` asks every provider at once and returns after each has answered, failed, or run out of time. `timeoutMs` is 4000 milliseconds unless the caller sets it, and `limit` is 8 results per scope. A provider that hasn't answered by then is reported in `errors`, and the other providers' results still return. A slow provider therefore delays the whole answer by up to `timeoutMs`, and a caller that shows results waits for that answer.

A result has an `id`, a `title`, an optional `subtitle` and `keywords`, and an `href` that opens it. Results rank by how well they match: an exact title match comes first, then a title prefix, a word prefix, a title substring, a subtitle match, and a keyword match. A provider that fails or isn't installed adds no result and doesn't hide the others. The box's own groups follow the same rule and the same limit of 8: `azure-double resource search` ranks each kind by its name as the title and its ID as the other field, and the box asks it for 8 of each kind. The box shows its own groups when the management API answers and the providers' groups when `runSearch` returns, and drops either answer when a newer query has replaced it.

## What the checks cover

The tests drive the built host in a real browser against a small fixture server, and read the registry directly. The browser is Microsoft Edge 159.0.4402.55 on Windows, driven by Playwright with the built `host.js` and `host.css`.

| What | How it is checked | Themes and size |
|---|---|---|
| Header action button | Axe tags `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, and `wcag22aa` find no violation. The icon's stroke measures at least 3:1 (WCAG 1.4.11). The focus ring measures at least 3:1 | Light and dark, 1280 pixels wide |
| Resource panel, its title, type, explanation, tab summary, selected tab, and tab content | Axe finds no violation. Each text color measures at least 4.5:1 (WCAG 1.4.3) | Light and dark, 1280 pixels wide |
| **Close** button | Tab reaches it, and its focus ring measures at least 3:1 | Light and dark, with reduced motion |
| Empty panel | Axe finds no violation, and the title measures at least 4.5:1 | Light and dark |
| Notice for refused providers | Axe finds no violation. The title, explanation, and list measure at least 4.5:1, and the icon at least 3:1 | Light and dark |
| Page, its groups, fields, and table | Axe finds no violation. The summary, legend, group text, label, column heading, row heading, and cell text measure at least 4.5:1 (WCAG 1.4.3). The text field's edge measures at least 3:1 (WCAG 1.4.11) | Light and dark, 1280 pixels wide |
| Controls on a page | The accessibility tree gives each control its name and description: the text fields **Search tasks** and **Task title**, the text area **Notes**, the switch **Hide finished tasks**, the checkboxes **Only tasks that are mine** and **Mark as urgent**, and the button **Add task**. The checkbox's focus ring measures at least 3:1, and the tooltip's text at least 4.5:1 | Light and dark |
| Page width | The page doesn't scroll sideways, and the table's region can be reached with the keyboard | 390 pixels wide |
| Panel width | The page doesn't scroll sideways, and the dialog fits the window | 320 pixels wide, and 390 pixels in the screenshot |
| Motion | The drawer slides only when motion is allowed | Reduced motion on and off |
| Search box with a search provider | The provider's scope shows as a group after the box's own groups, with at most 8 results, each opening its `href`. A provider that fails adds no group, and the box's own groups stay | Light, 1280 pixels wide |

The tests also check behavior: a provider that isn't installed adds no tab, no header action, and no request, and it appears once it is installed; the host leaves the portal unchanged when the server has no descriptor route; the header action is reached after the portal's own links and works with Enter and Space; tabs for every resource come first and a tab change removes the previous tab's content; and Escape closes the panel and returns focus. For pages, a provider that isn't installed adds no navigation entry and no request; the portal's own links keep their order; a page replaces the overview, keeps the **Test double** notice, and gives the overview back on the back button; moving to another page removes the first and moves the current marker; a change to a page's parameters reaches the page without mounting it again; a link that stays on the page, such as **Skip to content**, leaves the open page and its form state in place; a page's `set` after the person has left does nothing; a route or page listener that throws stops neither the other listeners nor the resource panel; a module can't listen to or clear the portal's own routes; an address that no listener heard waits for a listener that a module adds later, and that listener hears the address as it is then; a page that can't load, and a page that no provider adds, each explain themselves while the navigation keeps working; and filtering a table changes its rows and remembers the words in the address without a history entry.

The checks don't cover two things, and neither is verified: the **screen reader reading order**, and the **Windows high-contrast theme**. A forced-colors emulation in the browser isn't the Windows theme. Axe and the measured ratios find part of the problems, and a person still checks both before this page claims more.

## Check the host

Run these from `portal`; [`browser.mjs`](../../portal/browser.mjs) chooses the browser:

```console
npm run build
npm run check:extensions-dist
npm run test:extensions
```

`npm run check:extensions-dist` builds the host and every module in memory from their sources and compares the result byte for byte with `extensions/dist` and `extensions/modules`. It lists each file that differs, that is missing, or that a build doesn't make, and it exits with 1 when it finds any. Run it after a change to a file in `portal/extensions` to find out whether the committed build is current. `npm run build` rewrites both folders.

A module is a folder with a `module.json` manifest that names its entry scripts, its extra assets and an optional generate step. The build finds each manifest and writes the module to `extensions/modules/<folder>/`. `extensions/dist` holds only `host.js` and `host.css`, the files the crate embeds.

The crate's own test compares the files the executable embeds with `portal/extensions/dist`, so the embedded files are the committed build, and it fails when `dist` holds a folder. The `check:extensions-dist` command checks that the committed build is the build of the sources.

Run `node extensions/screenshots.mjs` from `portal` to retake the screenshots on this page. The script draws the numbered callouts onto the real page before it captures it, and its data is fictional.
